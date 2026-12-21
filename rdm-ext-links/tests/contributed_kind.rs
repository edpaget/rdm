//! A kind an extension declares is read as the core kinds are: `link.check`
//! and the kernel's `doc.tags` succeed over its valid documents, counting
//! their tags, and refuse a malformed one with the error an equally
//! malformed task gets, apart from the path it names.

use rdm_core::document::DeclaredKeys;
use rdm_ext_links::LinksExtension;
use rdm_ext_tasks::model::TaskStatus;
use rdm_extkit::Kit;
use rdm_host::{CallContext, Extension, ExtensionError, ExtensionHost, Host, Manifest, Ports};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{KindHooks, KindSpec, Layout, Roles};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde::Deserialize;
use serde_json::{Value, json};

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

const PROJECT: &str = "demo";
const WIDGET: &str = "projects/demo/widgets/w.md";
const TASK: &str = "projects/demo/tasks/t.md";

/// The widget kind's typed view.
#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Widget {
    title: String,
    status: TaskStatus,
    #[serde(default)]
    tags: Vec<String>,
}

impl DeclaredKeys for Widget {
    fn declared_keys() -> &'static [&'static str] {
        &["title", "status", "tags"]
    }
}

/// The extension that owns the widget kind, and offers no operation.
struct Widgets;

impl Extension for Widgets {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Kit::new("widgets").manifest("0.1.0", Vec::new())
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![KindSpec {
            name: "widget",
            id: "{widget}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/widgets/{widget}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: Some(|path, text| {
                rdm_core::io::parse_stored::<Widget>(path, text)
                    .map(|_| ())
                    .map_err(ViewError::new)
            }),
            hooks: KindHooks::default(),
            parts: None,
        }]
    }

    fn call(
        &mut self,
        op: &str,
        _input: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Err(Kit::new("widgets").unknown_operation(op))
    }
}

/// A document that is a valid task and a valid widget, of status `status`,
/// tagged `tag` and linking `target`.
fn text(status: &str, tag: &str, target: &str) -> String {
    format!(
        "---\nproject: {PROJECT}\ntitle: One\nstatus: {status}\npriority: medium\n\
         created: 2026-12-15\ntags:\n- {tag}\n---\n\nSee [it](rdm:{target}).\n"
    )
}

/// A project with widget `w` and task `t`, of the statuses given, each
/// linking the other.
fn seed(widget: &str, task: &str) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    for (path, text) in [
        (WIDGET, text(widget, "brass", "task/t")),
        (TASK, text(task, "steel", "widget/w")),
    ] {
        store.write(&RelPath::new(path).unwrap(), text).unwrap();
    }
    store.commit().unwrap();
    store
}

/// Operation `op` over the project in `store`, through a host over the core
/// kinds and the extension declaring `widget`.
fn call(store: &mut MemoryStore, op: &str) -> Result<Value, rdm_host::Error> {
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(LinksExtension::new()))
        .extension(Box::new(Widgets))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let context = CallContext::new(None);
    host.call(
        Ports::new(store, &context),
        op,
        json!({ "project": PROJECT }),
    )
    .map(|outcome| outcome.output)
}

#[test]
fn valid_documents_of_a_declared_kind_are_checked_and_counted() {
    let mut store = seed("open", "open");
    let report = call(&mut store, "link.check").unwrap();
    assert_eq!(report["links_checked"], 2, "{report}");
    assert_eq!(report["dangling"], json!([]), "{report}");

    let counts = call(&mut store, "doc.tags").unwrap();
    let counted: Vec<Value> = counts
        .as_array()
        .unwrap()
        .iter()
        .map(|count| {
            let kinds = &count["kinds"];
            json!([count["tag"], count["count"], kinds["widget"], kinds["task"]])
        })
        .collect();
    assert_eq!(
        counted,
        [json!(["brass", 1, 1, 0]), json!(["steel", 1, 0, 1])],
        "{counts}"
    );
}

#[test]
fn a_malformed_document_of_a_declared_kind_is_refused_as_a_malformed_task_is() {
    for op in ["link.check", "doc.tags"] {
        let error = |widget: &str, task: &str| {
            ExtensionError::from(call(&mut seed(widget, task), op).unwrap_err())
        };
        let widget = error("sideways", "open");
        let task = error("open", "sideways");
        assert!(
            widget.message.contains(WIDGET) && widget.message.contains("sideways"),
            "{op}: {widget}"
        );
        assert_eq!(widget.class, task.class, "{op}");
        assert_eq!(widget.code, task.code, "{op}");
        assert_eq!(widget.message.replace(WIDGET, TASK), task.message, "{op}");
    }
}
