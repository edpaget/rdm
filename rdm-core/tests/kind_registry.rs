//! Registering a new kind through the public API makes its documents
//! locatable and enumerable, with no change to rdm's path-handling code.

use rdm_core::builtin_kinds::{ACTIVE, TASK, builtin};
use rdm_core::kind::{Alias, AliasForm, Found, KindError, KindRegistry, KindSpec, Layout, Roles};
use rdm_core::store::{MemoryStore, RelPath, Store};

const WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{widget}",
    layouts: &[
        Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/archive/widgets/{widget}.md",
        },
    ],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: None,
        searchable: false,
    },
    references: &[],
    view_check: None,
};

/// The builtin registry with `spec` registered on a clone of it.
fn with(spec: KindSpec) -> KindRegistry {
    let mut registry = builtin().clone();
    registry.register(spec).unwrap();
    registry
}

fn put(store: &mut MemoryStore, path: &str, content: &str) {
    store
        .write(&RelPath::new(path).unwrap(), content.to_string())
        .unwrap();
}

fn ids(found: Vec<Found>) -> Vec<String> {
    found.into_iter().map(|f| f.at.id().to_string()).collect()
}

#[test]
fn registering_a_new_kind_makes_its_documents_enumerable() {
    let registry = with(WIDGET);
    let mut store = MemoryStore::new();
    for path in [
        "projects/p/widgets/a.md",
        "projects/p/widgets/b.md",
        "projects/p/widgets/notes.txt",
        "projects/p/widgets/sub/c.md",
        "projects/p/archive/widgets/z.md",
        "projects/q/widgets/x.md",
    ] {
        put(&mut store, path, "---\ntitle: W\n---\n");
    }
    put(
        &mut store,
        "projects/p/tasks/fix-it.md",
        "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n---\n",
    );
    let p = [("project", "p")];

    assert_eq!(
        ids(registry
            .enumerate(&store, "widget", Some("active"), &p)
            .unwrap()),
        ["a", "b"]
    );
    assert_eq!(
        ids(registry
            .enumerate(&store, "widget", Some("archive"), &p)
            .unwrap()),
        ["z"]
    );
    assert_eq!(
        ids(registry.enumerate(&store, "widget", None, &p).unwrap()),
        ["a", "b", "z"]
    );
    let everywhere: Vec<String> = registry
        .enumerate(&store, "widget", Some("active"), &[])
        .unwrap()
        .into_iter()
        .map(|f| f.path.as_str().to_string())
        .collect();
    assert_eq!(
        everywhere,
        [
            "projects/p/widgets/a.md",
            "projects/p/widgets/b.md",
            "projects/q/widgets/x.md"
        ]
    );

    assert_eq!(
        registry
            .classify("projects/p/widgets/a.md")
            .unwrap()
            .label(),
        "widget/a"
    );
    assert_eq!(
        registry
            .path("widget", "active", &[("project", "p"), ("widget", "a")])
            .unwrap()
            .as_str(),
        "projects/p/widgets/a.md"
    );

    // The builtin kinds are unchanged on the extended registry.
    assert_eq!(
        ids(registry.enumerate(&store, TASK, Some(ACTIVE), &p).unwrap()),
        ["fix-it"]
    );
    assert_eq!(
        ids(builtin().enumerate(&store, TASK, Some(ACTIVE), &p).unwrap()),
        ["fix-it"]
    );
    // And the builtin registry itself does not know the new kind.
    assert!(builtin().kind("widget").is_none());
}

#[test]
fn a_new_kind_can_declare_a_field_alias() {
    let mut widget = WIDGET;
    widget.aliases = &[Alias {
        var: "widget",
        form: AliasForm::U32,
        field: "n",
    }];
    let registry = with(widget);
    let mut store = MemoryStore::new();
    put(&mut store, "projects/p/widgets/bolt.md", "---\nn: 7\n---\n");
    put(&mut store, "projects/p/widgets/nut.md", "---\nn: 3\n---\n");
    let p = [("project", "p")];
    let resolve = |value: &str| {
        registry
            .resolve_alias(&store, "widget", "active", &p, "widget", value)
            .unwrap()
    };
    assert_eq!(resolve("7").as_deref(), Some("bolt"));
    assert_eq!(resolve("8"), None);
}

#[test]
fn a_layout_identical_to_a_registered_one_is_refused() {
    let mut registry = builtin().clone();
    let result = registry.register(KindSpec {
        name: "gadget",
        id: "{x}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/tasks/{x}.md",
        }],
        aliases: &[],
        roles: Roles::default(),
        references: &[],
        view_check: None,
    });
    assert!(
        matches!(result, Err(KindError::DuplicateLayout { .. })),
        "{result:?}"
    );
}
